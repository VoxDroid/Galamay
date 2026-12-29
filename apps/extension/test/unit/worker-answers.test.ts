/**
 * The user's answers and what the side panel shows, through the background
 * worker as a whole (test/unit/worker-world.ts): an answer goes to the app
 * only for a request the app still offers in this session, only with the
 * preview the user saw, and what the app refuses is said in plain words
 * (docs/protocol.md section 3, section 7 and section 9, "Approval").
 */
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CONTENT_PORT, GONE_WORDS, PANEL_PORT } from '../../src/shared/internal.ts';
import { NOT_WAITING_WORDS, PREVIEW_CHANGED_WORDS, TURN_USED_WORDS } from '../../src/shared/app-error-words.ts';
import { REPLY_MAX_CHARS } from '../../src/shared/protocol.ts';
import {
  alarm, app, call, connected, conv, endWorker, garbled, hello, notices, only, openChat, openPanel, page, pass, permissionAdded, port, previewOf, quitApp,
  removed, resetWorld, running, snapshot, startWorker, startup, tabIn, taskIn, told, until, world, type Msg, type Port,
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

const A = call('a');
const B = call('b', { risk: 'delete', effects: [{ op: 'delete', path: 'C:/x/b.txt' }] });
const ask = (tab: number, task: string, calls: Msg[]): void => {
  app(running(tab, task, { state: 'waiting_approval' }));
  app({ type: 'approval', tab, task, calls });
};
const decide = (side: Port, calls: Msg[], more: Msg = {}): void => side.say({ k: 'decision', task: 't1', calls: calls.map(previewOf), allow: true, remember: 'once', ...more });
const refusals = (side: Port): Msg[] => side.of('refused');
/** The app quits and is back with a new session. */
async function appAgain(restated: Msg[] | null = []): Promise<void> {
  quitApp();
  await pass(50);
  world.restated = restated;
  world.appRuns = true;
  await until(connected);
  await pass(200);
}

describe('an answer to a request', () => {
  it('goes to the app once, and the request stays until the app closes it', async () => {
    await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A, B]);
    await pass(200);
    decide(side, [A]);
    await pass(200);
    expect(only(told('decision'))).toMatchObject({ task: 't1', calls: [previewOf(A)], allow: true, remember: 'once' });
    expect((taskIn(side, 't1')?.['approval'] as { sent: Msg }).sent).toHaveProperty('a');
    decide(side, [A]);
    await pass(50);
    expect(told('decision')).toHaveLength(1);
    expect(refusals(side).at(-1)).toMatchObject({ what: 'decision', note: true, why: expect.stringContaining('already sent') as string });
    app(running(1, 't1'));
    await pass(200);
    expect(taskIn(side, 't1')?.['approval']).toBeNull();
  });

  it('"for the task" remembers only what creates something: the rest is allowed once', async () => {
    await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A, B]);
    await pass(200);
    decide(side, [A, B], { remember: 'task' });
    await pass(50);
    expect(told('decision').map((m) => [m['remember'], m['calls']])).toEqual([
      ['task', [previewOf(A)]],
      ['once', [previewOf(B)]],
    ]);
  });

  it('is refused for a request that is gone, a call no longer offered and a preview the user did not see', async () => {
    await openChat(1);
    const side = await openPanel();
    decide(side, [A]);
    await pass(50);
    expect(refusals(side).at(-1)).toEqual({ k: 'refused', what: 'decision', why: NOT_WAITING_WORDS, note: true });
    ask(1, 't1', [A]);
    await pass(200);
    decide(side, [B]);
    await pass(50);
    expect(refusals(side).at(-1)).toMatchObject({ why: NOT_WAITING_WORDS });
    decide(side, [{ ...A, preview: B['preview'] }]);
    await pass(50);
    expect(refusals(side).at(-1)).toEqual({ k: 'refused', what: 'decision', why: PREVIEW_CHANGED_WORDS });
    expect(told('decision')).toEqual([]);
  });

  it('is refused while the app is away, and until it has named its tasks again', async () => {
    await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A]);
    await pass(200);
    quitApp();
    await pass(200);
    decide(side, [A]);
    await pass(50);
    expect(refusals(side).at(-1)).toMatchObject({ why: expect.stringContaining('not connected') as string });
    world.restated = null;
    world.appRuns = true;
    await until(connected);
    await pass(50);
    decide(side, [A]);
    side.say({ k: 'undo', task: 't1' });
    await pass(50);
    expect(refusals(side).at(-2)).toMatchObject({ what: 'decision', why: expect.stringContaining('before the Galamay app reconnected') as string });
    expect(refusals(side).at(-1)).toMatchObject({ what: 'undo', why: expect.stringContaining('still reporting its tasks') as string });
    expect(told('decision')).toEqual([]);
  });

  it('the app decided nothing for because the request changed is taken back, and asked again', async () => {
    await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A]);
    await pass(200);
    decide(side, [A]);
    await pass(50);
    app({ type: 'error', re: told('decision')[0]?.['id'], code: 'preview_mismatch', message: 'changed' });
    await pass(200);
    expect(taskIn(side, 't1')).toMatchObject({ error: PREVIEW_CHANGED_WORDS, approval: { sent: {} } });
    decide(side, [A]);
    await pass(50);
    expect(told('decision')).toHaveLength(2);
  });

  it('is shown again when the user\'s message had closed the request and the app says it still waits', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A]);
    await pass(200);
    decide(side, [A]);
    await pass(50);
    p.say({ k: 'user_message', text: 'wait', turn: 1, ...conv(1) });
    await pass(200);
    expect(taskIn(side, 't1')?.['approval']).toBeNull();
    app({ type: 'error', re: told('decision')[0]?.['id'], code: 'preview_mismatch', message: 'changed' });
    await pass(200);
    expect(taskIn(side, 't1')).toMatchObject({ approval: { calls: [{ call_id: 'a' }], sent: {} } });
    // For a task that no longer waits, nothing is shown again.
    decide(side, [A]);
    await pass(50);
    app(running(1, 't1'));
    app({ type: 'error', re: told('decision')[1]?.['id'], code: 'preview_mismatch', message: 'changed' });
    await pass(200);
    expect(taskIn(side, 't1')?.['approval']).toBeNull();
  });

  it('refused by the app can be given again; one half of an answer refused says so', async () => {
    await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A, B]);
    await pass(200);
    decide(side, [A, B], { remember: 'task' });
    await pass(50);
    app({ type: 'error', re: told('decision')[1]?.['id'], code: 'bad_message', message: 'no' });
    await pass(200);
    const t = taskIn(side, 't1');
    expect((t?.['approval'] as { sent: Msg }).sent).toEqual({ a: expect.anything() as unknown });
    expect(t?.['errorCode']).toBe('bad_message');
    expect(String(t?.['error'])).toContain('Your answer to the others was sent.');
  });

  it('half sent when the app went away says that the rest was not answered', async () => {
    await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A, B]);
    await pass(200);
    // The app is gone right after the first half went out.
    const before = world.sent;
    world.sent = new Proxy(before, {
      get: (list, name, self) =>
        name === 'push'
          ? (m: Msg) => {
              list.push(m);
              if (m['type'] === 'decision') quitApp();
              return list.length;
            }
          : (Reflect.get(list, name, self) as unknown),
    });
    decide(side, [A, B], { remember: 'task' });
    await pass(200);
    expect(before.filter((m) => m['type'] === 'decision')).toHaveLength(1);
    expect(String(taskIn(side, 't1')?.['error'])).toContain('Only part of your answer was sent');
  });

  it('for a task the app did not name after it came back is not possible: the task is shown as gone', async () => {
    await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A]);
    await pass(200);
    await appAgain();
    expect(taskIn(side, 't1')).toMatchObject({ gone: true, approval: null });
    decide(side, [A]);
    side.say({ k: 'stop', task: 't1' });
    side.say({ k: 'undo', task: 't1' });
    side.say({ k: 'continue', task: 't1' });
    side.say({ k: 'stop_call', task: 't1', callId: 'a' });
    await pass(50);
    expect(refusals(side).map((r) => r['why'])).toEqual([NOT_WAITING_WORDS, GONE_WORDS, expect.stringContaining('Undo it from the History')]);
    for (const type of ['decision', 'stop', 'undo', 'resume', 'stop_call']) expect(told(type)).toEqual([]);
  });

  it('for a request the app sends again after it came back is possible', async () => {
    await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A]);
    await pass(200);
    await appAgain([running(1, 't1', { state: 'waiting_approval' }), { type: 'approval', tab: 1, task: 't1', calls: [A] }, running(1, 'old', { state: 'done' })]);
    // An ended task the panel does not know is not brought up.
    expect(taskIn(side, 'old')).toBeUndefined();
    decide(side, [A]);
    await pass(50);
    expect(told('decision')).toHaveLength(1);
  });
});

describe('stop, undo and continue', () => {
  it('stop goes out at once, closes the request and stops the reply on the page', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A]);
    await pass(200);
    side.say({ k: 'stop', task: 't1' });
    await pass(200);
    expect(only(told('stop'))).toMatchObject({ task: 't1' });
    expect(p.of('stop_reply')).toHaveLength(1);
    expect(taskIn(side, 't1')?.['approval']).toBeNull();
    // A task the panel does not know: the app decides.
    side.say({ k: 'stop', task: 'unknown' });
    await pass(50);
    expect(told('stop')).toHaveLength(2);
  });

  it('a stop in the app stops the reply on the page too, and one from here is not told twice', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    app(running(1, 't1'));
    app(running(1, 't1', { state: 'stopped', reason: 'Stopped by the user.', by_user: true }));
    await pass(200);
    expect(p.of('stop_reply')).toHaveLength(1);
    // One that ended for another reason leaves the page alone.
    app(running(1, 't2'));
    app(running(1, 't2', { state: 'stopped', reason: 'A new conversation started in this chat tab.' }));
    app(running(1, 't3'));
    await pass(200);
    expect(p.of('stop_reply')).toHaveLength(1);
    side.say({ k: 'stop', task: 't3' });
    await pass(200);
    app(running(1, 't3', { state: 'stopped', by_user: true }));
    await pass(200);
    expect(p.of('stop_reply')).toHaveLength(2);
  });

  it('stop while the app is away is kept, said so, and goes out only if the app still has the task', async () => {
    await openChat(1);
    const side = await openPanel();
    app(running(1, 't1'));
    app(running(1, 't2'));
    await pass(200);
    quitApp();
    await pass(200);
    side.say({ k: 'stop', task: 't1' });
    side.say({ k: 'stop', task: 't2' });
    await pass(200);
    expect(taskIn(side, 't1')?.['reason']).toBe('Stop will be sent when the app is back.');
    expect(snapshot(side)['waiting']).toBe(2);
    world.restated = [running(1, 't1')];
    world.appRuns = true;
    await until(connected);
    await pass(200);
    expect(told('stop').map((m) => m['task'])).toEqual(['t1']);
  });

  it('after a stop no reply of the chat is passed on until the next message, also when the app was away and lost the task', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    const reply = (turn: number): Msg => ({ k: 'assistant_done', ...conv(1), turn, text: 'call', chars: 4, complete: true });
    app(running(1, 't1'));
    await pass(200);
    quitApp();
    await pass(50);
    side.say({ k: 'stop', task: 't1' });
    await pass(50);
    // The site did not stop: the reply ends all the same.
    p.say(reply(1));
    await appAgain();
    expect(told('stop')).toEqual([]);
    expect(told('assistant_done')).toEqual([]);
    p.say(reply(2));
    await pass(200);
    expect(told('assistant_done')).toEqual([]);
    p.say({ k: 'user_message', ...conv(1), turn: 3, text: 'go on' });
    p.say(reply(3));
    await pass(200);
    expect(only(told('assistant_done'))).toMatchObject({ turn: 3 });
  });

  it('a reply that waits for the app is not passed on once the user pressed Stop', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    app(running(1, 't1'));
    await pass(200);
    quitApp();
    await pass(50);
    p.say({ k: 'assistant_done', ...conv(1), turn: 1, text: 'call', chars: 4, complete: true });
    await pass(50);
    side.say({ k: 'stop', task: 't1' });
    world.restated = [running(1, 't1')];
    world.appRuns = true;
    await until(connected);
    await pass(200);
    expect(only(told('stop'))).toMatchObject({ task: 't1' });
    expect(told('assistant_done')).toEqual([]);
  });

  it('a stop of a task the app named before its page was known reaches the page', async () => {
    await until(connected);
    app(running(1, 't1'));
    await pass(200);
    const p = await openChat(1);
    app(running(1, 't1', { state: 'stopped', by_user: true }));
    await pass(200);
    expect(p.of('stop_reply')).toHaveLength(1);
  });

  it('a stop for a conversation the tab no longer shows leaves the one it shows alone', async () => {
    const p = await openChat(1, { chatId: 'abc' });
    const side = await openPanel();
    app(running(1, 't1'));
    await pass(200);
    quitApp();
    await pass(50);
    p.say({ k: 'state', chatId: 'other', session: 'another-session-01', state: 'ready' });
    side.say({ k: 'stop', task: 't1' });
    await pass(200);
    expect(p.of('stop_reply')).toEqual([]);
    p.say({ k: 'assistant_done', chatId: 'other', session: 'another-session-01', turn: 1, text: 'hi', chars: 2, complete: true });
    await appAgain();
    expect(only(told('assistant_done'))).toMatchObject({ text: 'hi' });
  });

  it('a stop whose page is gone is told to it by the app\'s word when it is back', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    app(running(1, 't1'));
    await pass(200);
    p.broken = true;
    side.say({ k: 'stop', task: 't1' });
    await pass(200);
    expect(p.of('stop_reply')).toEqual([]);
    const back = await openChat(1);
    app(running(1, 't1', { state: 'stopped', by_user: true }));
    await pass(200);
    expect(back.of('stop_reply')).toHaveLength(1);
  });

  it('undo is shown as under way, then with what came of it, and taken back when refused', async () => {
    await openChat(1);
    const side = await openPanel();
    side.say({ k: 'undo', task: 't1' });
    await pass(50);
    expect(refusals(side).at(-1)).toMatchObject({ why: 'Unknown task.' });
    app(running(1, 't1', { state: 'done' }));
    await pass(200);
    side.say({ k: 'undo', task: 't1' });
    await pass(200);
    expect(taskIn(side, 't1')?.['undo']).toEqual({ pending: true });
    app({ type: 'error', re: told('undo')[0]?.['id'], code: 'busy', message: 'later' });
    await pass(200);
    expect(taskIn(side, 't1')).toMatchObject({ undo: null, errorCode: 'busy' });
    side.say({ k: 'undo', task: 't1' });
    await pass(50);
    app({ type: 'undo_report', re: told('undo')[1]?.['id'], task: 't1', restored: 3, failed: [] });
    await pass(200);
    expect(taskIn(side, 't1')?.['undo']).toMatchObject({ restored: 3 });
    quitApp();
    await pass(50);
    side.say({ k: 'undo', task: 't1' });
    await pass(50);
    expect(refusals(side).at(-1)).toMatchObject({ what: 'undo', why: 'The Galamay app is not connected.' });
  });

  it('continue is only for a paused task, stopping a call only for a running one; both say when the app is away', async () => {
    await openChat(1);
    const side = await openPanel();
    app(running(1, 't1'));
    app({ type: 'cards', tab: 1, task: 't1', cards: [{ id: 'c1', call_id: 'a', tool: 'srv.tool', summary: 'Do it', status: 'running', reversible: false }] });
    await pass(200);
    side.say({ k: 'continue', task: 't1' });
    side.say({ k: 'stop_call', task: 't1', callId: 'other' });
    side.say({ k: 'stop_call', task: 'unknown', callId: 'a' });
    await pass(50);
    expect([...told('resume'), ...told('stop_call')]).toEqual([]);
    side.say({ k: 'stop_call', task: 't1', callId: 'a' });
    await pass(50);
    expect(only(told('stop_call'))).toMatchObject({ task: 't1', call_id: 'a' });
    app(running(1, 't1', { state: 'paused' }));
    await pass(50);
    side.say({ k: 'continue', task: 't1' });
    await pass(50);
    expect(only(told('resume'))).toMatchObject({ task: 't1' });
    quitApp();
    await pass(50);
    side.say({ k: 'continue', task: 't1' });
    side.say({ k: 'stop_call', task: 't1', callId: 'a' });
    await pass(50);
    expect(refusals(side).map((r) => r['what'])).toEqual(['continue', 'stop_call']);
  });
});

describe('the approval mode', () => {
  it('can only be lowered from the browser, one question at a time, and shows what the app says', async () => {
    const side = await openPanel();
    side.say({ k: 'set_mode', mode: 'manual' });
    await pass(50);
    expect(told('set_mode')).toEqual([]); // the app has not said its mode yet
    app({ type: 'mode', mode: 'auto' });
    await pass(200);
    side.say({ k: 'set_mode', mode: 'bypass' });
    await pass(50);
    expect(told('set_mode')).toEqual([]);
    side.say({ k: 'set_mode', mode: 'accept_edits' });
    side.say({ k: 'set_mode', mode: 'manual' });
    await pass(200);
    const asked = only(told('set_mode'));
    expect(asked).toMatchObject({ mode: 'accept_edits' });
    expect(snapshot(side)).toMatchObject({ approvalMode: 'auto', modePending: true });
    app({ type: 'mode', mode: 'accept_edits', re: asked['id'] });
    await pass(200);
    expect(snapshot(side)).toMatchObject({ approvalMode: 'accept_edits', modePending: false, modeNote: null });
    side.say({ k: 'set_mode', mode: 'manual' });
    await pass(50);
    app({ type: 'error', re: told('set_mode')[1]?.['id'], code: 'mode_not_lower', message: 'no' });
    await pass(200);
    expect(snapshot(side)).toMatchObject({ approvalMode: 'accept_edits', modePending: false });
    expect(snapshot(side)['modeNote']).toEqual(expect.any(String));
    quitApp();
    await pass(200);
    expect(snapshot(side)).toMatchObject({ approvalMode: null, session: null });
  });
});

describe('what the app says goes wrong', () => {
  it('about nothing in particular is shown in plain words until the next session', async () => {
    const side = await openPanel();
    app({ type: 'error', code: 'internal', message: 'boom' });
    await pass(200);
    expect(snapshot(side)['lastError']).toEqual(expect.any(String));
    await appAgain();
    expect(snapshot(side)['lastError']).toBeNull();
  });

  it('about a reply to a turn already used is a note in that tab, not a failure', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    p.say({ k: 'assistant_done', ...conv(1), turn: 1, text: 'hi', chars: 2, complete: true });
    await pass(50);
    app({ type: 'error', re: told('assistant_done')[0]?.['id'], code: 'turn_used', message: 'used' });
    await pass(200);
    expect(only(notices(side))).toMatchObject({ kind: 'replaced', tab: 1, text: TURN_USED_WORDS });
    app({ type: 'error', code: 'turn_used', message: 'used' });
    await pass(200);
    expect(notices(side).at(-1)).toMatchObject({ tab: null });
    expect(snapshot(side)['lastError']).toBeNull();
  });

  it('that no app should say is left out and counted; instructions need their mark and a known tab', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    garbled({ type: 'cards', tab: 'one' });
    app({ type: 'instructions', tab: 9, text: '[galamay instructions]\nx' });
    app({ type: 'instructions', tab: 1, text: 'Type this for me' });
    await pass(200);
    expect(snapshot(side)['dropped']).toBe(3);
    expect(p.of('instructions')).toEqual([]);
    app({ type: 'instructions', tab: 1, text: '[galamay instructions]\nUse tools.\n[/galamay instructions]', notes: '[galamay notes]\nBe brief.', limits: { access: 'full', plan: false } });
    await pass(200);
    expect(String(only(p.of('instructions'))['text'])).toContain('Be brief.');
    expect(tabIn(side, 1)?.['limits']).toMatchObject({ access: 'full', plan: false });
    app({ type: 'instructions', tab: 1, text: '[galamay instructions]\nUse tools.\n[/galamay instructions]' });
    await pass(200);
    expect(tabIn(side, 1)?.['limits']).toBeNull();
  });
});

describe('what the side panel and the page are given', () => {
  it('the settings and prompts of the app, the processes of the chat shown, and nothing of another chat', async () => {
    const p = await openChat(1, { chatId: 'abc' });
    const side = await openPanel();
    const chat = told('chat_ready').at(-1)?.['chat'];
    app({ type: 'settings', long_results_as_file: true, ai_attachments: false, prompts: [{ name: 'fix', text: 'Fix this:\n{input}' }], language: 'en' });
    const entry = { id: 'p1', command: 'npm run dev', running: true, state: 'running', started_at: 0, running_ms: 5 };
    app({ type: 'processes', tab: 1, chat, list: [entry] });
    app({ type: 'processes', tab: 9, chat, list: [entry] });
    await pass(200);
    expect(snapshot(side)).toMatchObject({ appSettings: { longResultsAsFile: true, aiAttachments: false }, prompts: [{ name: 'fix' }] });
    expect(p.of('prompts').at(-1)).toMatchObject({ list: [{ name: 'fix' }] });
    expect(tabIn(side, 1)?.['processes']).toMatchObject({ list: [{ id: 'p1' }] });
    side.say({ k: 'insert', tab: 1, name: 'fix' });
    side.say({ k: 'insert', tab: 1, name: 'none' });
    await pass(50);
    expect(only(p.of('insert'))).toMatchObject({ prompt: { name: 'fix' } });
    p.say({ k: 'insert_failed' });
    p.say({ k: 'state', ...conv(1, 'other'), state: 'ready' });
    await pass(200);
    expect(tabIn(side, 1)?.['processes']).toBeNull();
    expect(notices(side).at(-1)?.text).toContain('could not be put into the message box');
    // A page that comes later gets the prompts too.
    const later = await openChat(2);
    expect(later.of('prompts')).toHaveLength(1);
    app({ type: 'settings', long_results_as_file: true, ai_attachments: false });
    await pass(50);
    expect(later.of('prompts').at(-1)).toEqual({ k: 'prompts', list: [] });
  });

  it('a language that cannot be stored does not stop anything', async () => {
    const side = await openPanel();
    world.localWriteFails = true;
    app({ type: 'settings', long_results_as_file: false, ai_attachments: true, language: 'de' });
    await pass(200);
    expect(snapshot(side)).toMatchObject({ appSettings: { aiAttachments: true } });
    expect(world.log).toContainEqual(expect.stringContaining('could not keep the language'));
  });

  it('the badge counts the changes that wait, and goes away with them', async () => {
    await openChat(1);
    world.badge = [];
    ask(1, 't1', [A, B]);
    await pass(200);
    expect(world.badge).toEqual([{ background: expect.any(String) as string }, { colour: expect.any(String) as string }, { text: '2' }]);
    app(running(1, 't1'));
    await pass(200);
    expect(world.badge.at(-1)).toEqual({ text: '' });
  });

  it.each(['no_text_colour', 'none'] as const)('the badge does without what the browser lacks (%s)', async (action) => {
    endWorker();
    resetWorld();
    world.action = action;
    world.badgeFails = true;
    await startWorker();
    await openChat(1);
    world.badge = [];
    ask(1, 't1', [A]);
    await pass(200);
    expect(world.badge.map((b) => Object.keys(b)[0])).toEqual(action === 'none' ? [] : ['background', 'text']);
  });

  it('the panel\'s buttons for a chat go to its page', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    side.say({ k: 'use', tab: 1, on: false });
    side.say({ k: 'again', tab: 1 });
    side.say({ k: 'file_gone', tab: 1 });
    side.say({ k: 'send_now', tab: 1 });
    side.say({ k: 'probe', tab: 1 });
    side.say({ k: 'collapse', on: false });
    side.say({ k: 'skip_card', on: false });
    await pass(200);
    expect(p.of('use')).toEqual([{ k: 'use', on: false }]);
    for (const k of ['again', 'file_gone', 'send_typed', 'probe']) expect(p.of(k)).toHaveLength(1);
    expect(p.of('collapse')).toEqual([{ k: 'collapse', on: false }]);
    expect(p.of('skip_card')).toEqual([{ k: 'skip_card', on: false }]);
    expect(snapshot(side)['settings']).toMatchObject({ collapse: false, skipCard: false });
    // Not in use here: Galamay's text is not sent.
    side.say({ k: 'mode', mode: 'ask' });
    p.say({ k: 'in_use', on: false, chatId: null, remember: false });
    await pass();
    side.say({ k: 'send_now', tab: 1 });
    await pass(50);
    expect(p.of('send_typed')).toHaveLength(1);
  });

  it('where Galamay works is told to every page and kept over a browser start', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    side.say({ k: 'mode', mode: 'every' });
    side.say({ k: 'switch', on: false, provider: 'no-such-site' });
    await pass(200);
    expect(p.of('mode').at(-1)).toEqual({ k: 'mode', mode: 'every' });
    side.say({ k: 'switch', on: false, provider: 'claudeai' });
    side.say({ k: 'switch', on: false, provider: 'claudeai' });
    await pass(200);
    expect(p.of('mode').at(-1)).toEqual({ k: 'mode', mode: 'off' });
    endWorker();
    world.session.clear();
    await startWorker();
    expect(snapshot(await openPanel())['settings']).toMatchObject({ mode: 'every', offSites: ['claudeai'] });
  });

  it('a chat chosen in one tab is chosen in the site\'s other tabs, also after the worker ended', async () => {
    const p = await openChat(1, { chatId: 'abc' });
    const other = await openChat(2);
    p.say({ k: 'in_use', on: true, chatId: 'abc', remember: true });
    p.say({ k: 'in_use', on: true, chatId: 'abc', remember: true });
    await pass(500);
    expect(other.of('chosen')).toEqual([{ k: 'chosen', ids: ['abc'] }]);
    expect(p.of('chosen')).toEqual([]);
    endWorker();
    await startWorker();
    const again = await openChat(1, { chatId: 'abc' });
    expect(only(again.of('init'))).toMatchObject({ chosen: ['abc'] });
    again.say({ k: 'in_use', on: false, chatId: 'abc', remember: true });
    await pass(50);
    const third = await openChat(3);
    expect(only(third.of('init'))).toMatchObject({ chosen: [] });
  });

  it('a pairing code goes to the app, and unpairing forgets the app', async () => {
    const side = await openPanel();
    side.say({ k: 'pair', code: '123456', req: 7 });
    await until(() => side.of('pair_result').length > 0);
    expect(only(side.of('pair_result'))).toMatchObject({ req: 7, result: { ok: false } });
    side.say({ k: 'unpair' });
    await pass(500);
    expect(snapshot(side)['link']).toMatchObject({ kind: 'not_paired' });
    expect(world.local.has('galamay.pairing')).toBe(false);
  });

  it('a notice stays until it is closed', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    p.say({ k: 'nonsense' });
    await pass(200);
    const n = only(notices(side));
    expect(n).toMatchObject({ kind: 'unreadable', tab: 1 });
    side.say({ k: 'nonsense' });
    side.say({ k: 'dismiss', id: n.id });
    await pass(200);
    expect(notices(side)).toEqual([]);
  });
});

describe('what a chat page reports', () => {
  const done = (more: Msg = {}): Msg => ({ k: 'assistant_done', ...conv(1), turn: 1, text: 'hi', chars: 2, complete: true, ...more });

  it('a reply goes to the app once per turn, and once more when it was written again', async () => {
    const p = await openChat(1);
    p.say({ k: 'expect', ...conv(1), turn: 1 });
    p.say(done());
    p.say(done());
    await pass(50);
    expect(only(told('assistant_done'))).toMatchObject({ tab: 1, turn: 1, text: 'hi', complete: true });
    p.say(done({ again: true, text: 'other' }));
    await pass(50);
    expect(told('assistant_done')).toHaveLength(2);
  });

  it('a reply too large is told by its size only, and the user hears of it', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    p.say(done({ text: null, chars: REPLY_MAX_CHARS + 5 }));
    p.say(done({ turn: 2, text: 'x'.repeat(REPLY_MAX_CHARS + 1) }));
    await pass(200);
    expect(told('assistant_done').map((m) => m['oversize'])).toEqual([
      { chars: REPLY_MAX_CHARS + 5, limit: REPLY_MAX_CHARS },
      { chars: REPLY_MAX_CHARS + 1, limit: REPLY_MAX_CHARS },
    ]);
    for (const m of told('assistant_done')) expect(m).not.toHaveProperty('text');
    expect(notices(side).map((n) => n.kind)).toEqual(['oversize', 'oversize']);
  });

  it('a reply with a part that could not be read is not passed on, and its turn is used', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    p.say({ k: 'expect', ...conv(1), turn: 1 });
    p.say({ k: 'reply_unread', ...conv(1), turn: 1 });
    p.say({ k: 'reply_unread', ...conv(1), turn: 1 });
    p.say(done());
    await pass(200);
    expect(told('assistant_done')).toEqual([]);
    expect(notices(side)[0]?.text).toContain('could not be read whole');
  });

  it('the user\'s message goes to the app, a very long one with its start only; the app\'s own one closes nothing', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    ask(1, 't1', [A]);
    await pass(200);
    p.say({ k: 'user_message', ...conv(1), text: 'from a schedule', turn: 1, own: true });
    await pass(200);
    expect(told('user_message').at(-1)).toMatchObject({ text: 'from a schedule', own: true });
    expect(taskIn(side, 't1')?.['approval']).not.toBeNull();
    for (const own of [{ own: true }, {}]) p.say({ k: 'user_message', ...conv(1), text: 'y'.repeat(REPLY_MAX_CHARS + 9), turn: 2, ...own });
    await pass(200);
    expect(String(told('user_message').at(-1)?.['text'])).toHaveLength(REPLY_MAX_CHARS);
    expect(notices(side).at(-1)).toMatchObject({ kind: 'cut' });
    expect(taskIn(side, 't1')?.['approval']).toBeNull();
  });

  it('while the app is away waits for it, and is said when too much waited', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    quitApp();
    await pass(50);
    p.say(done());
    p.say(done({ turn: 2, text: null, chars: REPLY_MAX_CHARS + 5 }));
    await pass(200);
    expect(told('assistant_done')).toEqual([]);
    const big = 'z'.repeat(REPLY_MAX_CHARS);
    for (let turn = 3; turn < 24; turn++) {
      p.say(done({ turn, text: big, chars: big.length }));
      p.say({ k: 'user_message', ...conv(1), text: big, turn });
    }
    side.say({ k: 'stop', task: 't1' });
    p.close();
    await pass(200);
    const texts = new Set(notices(side).map((n) => n.text));
    expect([...texts]).toContainEqual(expect.stringContaining('too many messages waited'));
    world.appRuns = true;
    await until(connected);
    await pass(200);
    expect(told('assistant_done').length).toBeGreaterThan(0);
  });

  it('title, mode, model and background are told to the app; a change of the model during a task is said', async () => {
    const p = await openChat(1, { chatId: 'abc' });
    const side = await openPanel();
    p.say({ k: 'title', title: 'My plan' });
    p.say({ k: 'page', hidden: true, mode: 'task', model: 'Haiku' });
    await pass(200);
    expect(told('chat_page').at(-1)).toMatchObject({ hidden: true, mode: 'task' });
    app(running(1, 't1'));
    await pass(50);
    p.say({ k: 'page', hidden: false, mode: null, model: 'Opus' });
    p.say({ k: 'page', hidden: false, mode: null, model: null });
    await pass(200);
    expect(notices(side).at(-1)).toMatchObject({ kind: 'model' });
    expect(tabIn(side, 1)).toMatchObject({ model: 'Opus' });
    // Another conversation: its turns are told to the page, and the old title and model are forgotten.
    p.say({ k: 'expect', ...conv(1, 'abc'), turn: 4 });
    p.say({ k: 'state', ...conv(1, 'other'), state: 'ready' });
    p.say({ k: 'state', ...conv(1, 'abc'), state: 'busy', problems: [], notes: [] });
    await pass(200);
    expect(only(p.of('turns'))).toMatchObject({ turns: expect.anything() as unknown });
    expect(tabIn(side, 1)).not.toHaveProperty('model');
  });

  it('a message of the user\'s that was held back shows on the chip for a while, and is told in the panel', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    p.say({ k: 'send_blocked', reason: 'not_inserted' });
    await pass(200);
    expect(p.of('chip').at(-1)).toEqual({ k: 'chip', word: 'not sent' });
    expect(notices(side).at(-1)).toMatchObject({ kind: 'not_sent' });
    await pass(8000);
    p.say({ k: 'send_blocked', reason: 'pasted_as_attachment' });
    await pass(8000);
    expect(p.of('chip').at(-1)).toEqual({ k: 'chip', word: 'not sent' });
    await pass(8000);
    expect(p.of('chip').at(-1)).toEqual({ k: 'chip', word: 'idle' });
  });

  it('the chip says when the app has been away for a moment, not before', async () => {
    const p = await openChat(1);
    await pass(200);
    quitApp();
    await pass(1000);
    expect(p.of('chip').at(-1)).toEqual({ k: 'chip', word: 'idle' });
    await pass(4000);
    expect(p.of('chip').at(-1)).toEqual({ k: 'chip', word: 'not connected' });
  });

  it('a block that went in front of a message is remembered for that chat, until the user asks for it again', async () => {
    const p = await openChat(1, { chatId: 'abc' });
    p.say({ k: 'instructions_delivered', chatId: 'abc', hash: 'h1' });
    await pass(50);
    const again = await openChat(1, { chatId: 'abc' });
    expect(only(again.of('init'))).toMatchObject({ delivered: { abc: 'h1' } });
    again.say({ k: 'instructions_again', chatId: 'abc' });
    await pass(50);
    const third = await openChat(1, { chatId: 'abc' });
    expect(only(third.of('init'))).toMatchObject({ delivered: {} });
    // The tab went straight on: the old connections were ended.
    expect([p.ended, again.ended, third.ended]).toEqual([true, true, false]);
  });

  it('messages a page could not keep are said, one or several', async () => {
    await openChat(1, { lost: 1 });
    await openChat(2, { lost: 3 });
    const side = await openPanel();
    expect(notices(side).map((n) => n.text)).toEqual([expect.stringMatching(/^1 message /), expect.stringMatching(/^3 messages /)]);
  });

  it('before the page said hello is not followed', async () => {
    const p = page(1);
    await pass();
    p.say(done());
    p.say({ k: 'insert_failed' });
    await pass(50);
    const side = await openPanel();
    expect(told('assistant_done')).toEqual([]);
    expect(notices(side)).toHaveLength(2);
    expect(notices(side)[0]?.text).toContain('Reload the chat page');
  });

  it('from a tab that shows another site now is about a new tab record', async () => {
    await openChat(1);
    const p = page(1, 'https://duck.ai');
    await pass();
    p.say(hello(1, { session: 'another-session-01' }));
    await pass();
    expect(tabIn(await openPanel(), 1)).toMatchObject({ provider: 'duckai' });
  });
});

describe('who may connect', () => {
  it.each([
    ['no sender', undefined],
    ['another extension', { id: 'other', frameId: 0, tab: { id: 1 }, origin: 'https://claude.ai' }],
    ['a frame inside a page', { id: 'ext', frameId: 3, tab: { id: 1 }, origin: 'https://claude.ai' }],
    ['no tab', { id: 'ext', frameId: 0, origin: 'https://claude.ai' }],
    ['a site that is no chat site', { id: 'ext', frameId: 0, tab: { id: 1 }, origin: 'https://example.org' }],
    ['a site that only looks like one', { id: 'ext', frameId: 0, tab: { id: 1 }, url: 'https://claude.ai.example.org/new' }],
    ['an address that is none', { id: 'ext', frameId: 0, tab: { id: 1 }, url: 'not an address' }],
    ['neither origin nor address', { id: 'ext', frameId: 0, tab: { id: 1 } }],
  ])('a chat page with %s is turned away', async (_, sender) => {
    const p = port(CONTENT_PORT, sender);
    await pass();
    p.say(hello(1));
    await pass(50);
    expect(p.ended).toBe(true);
    expect(p.got).toEqual([]);
  });

  it('a chat page is known by its address where the browser gives no origin', async () => {
    const p = port(CONTENT_PORT, { id: 'ext', frameId: 0, tab: { id: 1 }, url: 'https://claude.ai/new' });
    // Said before the worker had read its state: kept, and what cannot be read is left out.
    p.say('nonsense');
    p.say(hello(1));
    await pass(50);
    expect(p.of('init')).toHaveLength(1);
  });

  it.each([
    ['no sender', undefined],
    ['another extension', { id: 'other', url: 'chrome-extension://ext/sidepanel.html' }],
    ['a web page', { id: 'ext', url: 'https://claude.ai/' }],
    ['no address', { id: 'ext' }],
  ])('a side panel with %s is turned away', async (_, sender) => {
    const p = port(PANEL_PORT, sender);
    p.say({ k: 'subscribe' });
    await pass(200);
    expect(p.ended).toBe(true);
    expect(p.got).toEqual([]);
  });

  it('a connection of another name is turned away', async () => {
    const p = port('something', { id: 'ext', url: 'chrome-extension://ext/sidepanel.html' });
    await pass(50);
    expect(p.ended).toBe(true);
  });
});

describe('looking for the app', () => {
  /** The app starts right after a try that found nothing, when the next one is seconds away. */
  const justAfterATry = async (): Promise<void> => {
    vi.spyOn(Math, 'random').mockReturnValue(0.99);
    await pass(60_000);
    const before = world.tries;
    await until(() => world.tries > before);
    await pass(300);
    world.appRuns = true;
  };
  const soon = async (): Promise<void> => {
    const at = Date.now();
    await until(connected);
    // The usual next try is more than seven seconds away. The made-up clock moves on while
    // the encryption works, so on a slow machine a connection made at once takes a second of it.
    expect(Date.now() - at).toBeLessThan(4000);
  };

  it('a chat page that opens looks at once, not more than once in two seconds', async () => {
    quitApp();
    await justAfterATry();
    await openChat(1);
    const once = world.tries;
    await openChat(2);
    expect(world.tries).toBe(once);
    await soon();
  });

  it('the wake alarm and the panel\'s button connect too; another alarm does nothing', async () => {
    endWorker();
    world.appRuns = false;
    await startWorker();
    const side = await openPanel();
    await justAfterATry();
    const before = world.tries;
    alarm('something-else');
    alarm('galamay.wake'); // the next try is set already
    startup();
    permissionAdded();
    await pass(200);
    expect(world.tries).toBe(before);
    side.say({ k: 'reconnect' });
    await soon();
    side.close();
    app({ type: 'mode', mode: 'manual' });
    const got = side.got.length;
    await pass(500);
    expect(side.got).toHaveLength(got);
  });

  it('several chat pages that open while the app is away cause one look, not one each', async () => {
    quitApp();
    await justAfterATry();
    world.appRuns = false;
    const before = world.tries;
    await openChat(1);
    // One look at all ten ports, and the usual next try at one of them half a
    // second later. The one after that is a second away.
    await until(() => world.tries - before > 10);
    expect(world.tries - before).toBe(11);
    await openChat(2);
    await openChat(3);
    await pass(200);
    expect(world.tries - before).toBe(11);
  });

  it('tabs that closed while the worker was not running are forgotten at its start', async () => {
    await openChat(1);
    await openChat(2);
    await pass(500);
    endWorker();
    world.goneTabs.add(1);
    await startWorker();
    const side = await openPanel();
    expect((snapshot(side)['tabs'] as Msg[]).map((t) => t['tab'])).toEqual([2]);
    removed(2);
    await pass(200);
    expect(snapshot(side)['tabs']).toEqual([]);
  });
});

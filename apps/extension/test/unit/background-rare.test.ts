/**
 * The background worker's rare ways, as a whole (test/unit/worker-world.ts):
 * what was kept in the browser from before, a message from the app that is
 * handled after the app has gone, a page that talks without saying hello, and
 * sends that lose their tab or their waiter on the way.
 */
import { createHash } from 'node:crypto';
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { reviveState, sendKey } from '../../src/background/state.ts';
import { answerTo, app, endWorker, notices, openChat, openPanel, page, pass, quitApp, removed, resetWorld, snapshot, startWorker, tabIn, taskIn, told, until, world, type Msg } from './worker-world.ts';

beforeEach(() => {
  vi.useFakeTimers();
  resetWorld();
});
afterEach(() => {
  endWorker();
  vi.restoreAllMocks();
  vi.useRealTimers();
});
afterAll(() => vi.unstubAllGlobals());

const record = (tab: number, provider: string): Msg => ({
  tab,
  provider,
  chat: `chat-${String(tab)}`,
  chatId: null,
  session: `test-session-${String(tab).padStart(4, '0')}`,
  state: 'ready',
  live: true,
  instructions: null,
  delivered: {},
  expect: null,
  reported: {},
});
const kept = (state: Msg): void => void world.session.set('galamay.state', state);

describe('what was kept in the browser from before', () => {
  it('shows a tab of a site this version does not have by the name it was kept with, and with nothing of its page', async () => {
    kept({ tabs: { '7': { ...record(7, 'a-site-of-an-older-version'), problems: ['off_route'], notes: ['reasoning'] } } });
    await startWorker();
    const side = await openPanel();
    expect(tabIn(side, 7)).toMatchObject({ providerName: 'a-site-of-an-older-version', live: false, problems: [], notes: [] });
  });

  it('keeps only the cards that are cards', () => {
    const state = reviveState({ tasks: { t1: { task: 't1', cards: [null, 7, { id: 3 }, { id: 'c1' }] } } });
    expect(state.tasks['t1']?.cards).toEqual([{ id: 'c1' }]);
  });

  it('says which kept messages could not be sent: an answer that waited behind too many, and one too large to send', async () => {
    const decision = { type: 'decision', task: 't1', call_ids: ['a'], previews: ['P'.repeat(43)], decision: 'allow', remember: 'once' };
    const large = { type: 'user_message', tab: 1, chat: 'chat-1', text: 'x'.repeat(1_200_000), turn: 1 };
    kept({ outbox: [decision, ...Array.from({ length: 199 }, () => ({ type: 'chat_closed', tab: 9 })), large] });
    await startWorker();
    const side = await openPanel();
    const said = notices(side).map((n) => n.text);
    expect(said).toContain('Your answer to a request was not passed to the app: too many messages waited while the app was away.');
    expect(said).toContain('A message you wrote in the chat was too large to pass to the app and was not sent.');
    expect(told('decision')).toEqual([]);
    expect(told('user_message')).toEqual([]);
    expect(told('chat_closed')).toHaveLength(199);
  });
});

describe('the app gone before what it said was taken up', () => {
  it('does not count its task list as complete: nothing is shown as gone', async () => {
    kept({ tasks: { t1: { task: 't1', tab: 1, state: 'running', reason: null, cards: [], approval: null, undo: null, error: null, updatedAt: 1, session: 'before' } } });
    world.restated = null;
    await startWorker();
    app({ type: 'synced', tasks: 0 });
    quitApp();
    await pass(200);
    const side = await openPanel();
    expect(taskIn(side, 't1')?.['gone']).toBeUndefined();
    expect(world.log.filter((l) => l.includes('the app named'))).toEqual([]);
  });
});

describe('a page that talks before it has said hello, on a tab known from before', () => {
  it('is heard, and the app is told of no chat for it', async () => {
    kept({ tabs: { '1': record(1, 'claude') } });
    await startWorker();
    const p = page(1);
    await pass();
    p.say({ k: 'title', title: 'A title' });
    p.say({ k: 'page', hidden: true, mode: 'task', model: null });
    p.say({ k: 'in_use', on: true, chatId: null, remember: false });
    const asked = app({ type: 'set_page_mode', tab: 1, mode: 'task' });
    await pass(50);
    p.say({ k: 'mode_result', rid: p.of('set_mode')[0]?.['rid'], result: 'ok', mode: 'task' });
    await pass(200);
    expect(answerTo(asked)).toMatchObject({ ok: true, mode: 'task' });
    expect(told('chat_ready')).toEqual([]);
    expect(told('chat_title')).toEqual([]);
    expect(told('chat_page')).toEqual([]);
  });
});

describe('a send that loses what it waited on', () => {
  const bytes = new TextEncoder().encode('hello file');
  const file = { id: 'a1', name: 'notes.txt', mime: 'text/plain', bytes: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') };
  const send = (): string => app({ type: 'send_text', tab: 1, task: 't1', seq: 1, text: '[galamay results]\nok', attachments: [file] });
  const part = async (): Promise<void> => {
    await until(() => told('get_attachment').length > 0, 'the question for the file');
    app({ type: 'attachment_part', re: String(told('get_attachment')[0]?.['id']), task: 't1', attachment: 'a1', offset: 0, data: btoa('hello file'), last: true });
  };

  it('types nothing when its tab is closed while the file is fetched', async () => {
    await startWorker();
    const p = await openChat(1);
    const id = send();
    await until(() => told('get_attachment').length > 0, 'the question for the file');
    removed(1);
    await part();
    await pass(5000);
    expect(p.of('send_text')).toEqual([]);
    expect(p.of('file')).toEqual([]);
    expect(answerTo(id)).toMatchObject({ ok: false });
  });

  it('is refused as a file that could not be fetched when the file cannot be checked', async () => {
    await startWorker();
    const p = await openChat(1);
    vi.spyOn(crypto.subtle, 'digest').mockRejectedValueOnce(new Error('no digest here'));
    const id = send();
    await part();
    await until(() => answerTo(id) !== undefined);
    expect(answerTo(id)).toMatchObject({ ok: false, error: ATTACH_WORDS.fetch });
    expect(p.of('send_text')).toEqual([]);
  });

  it('answers the app once when the page says twice that it waits for its tab to be shown', async () => {
    await startWorker();
    const p = await openChat(1);
    const id = app({ type: 'send_text', tab: 1, task: 't1', seq: 1, text: '[galamay results]\nok' });
    await until(() => p.of('send_text').length > 0);
    const parked = { k: 'parked', key: p.of('send_text')[0]?.['key'], on: true };
    p.say(parked);
    p.say(parked);
    await pass(50);
    expect(world.sent.filter((m) => m['re'] === id)).toMatchObject([{ ok: false, error: 'chat_busy' }]);
    p.say({ k: 'delivery', rid: p.of('send_text')[0]?.['rid'], key: parked.key, ok: true });
    await pass(50);
    // The result is kept: the app's next question is answered with it, and nothing is typed again.
    const again = app({ type: 'send_text', tab: 1, task: 't1', seq: 1, text: '[galamay results]\nok' });
    await pass(50);
    expect(answerTo(again)).toMatchObject({ ok: true });
    expect(p.of('send_text')).toHaveLength(1);
  });
});

describe('the page says it waits for its tab before the record of the send is stored', () => {
  it('the app hears that the chat is busy, once, and the user that nothing was typed', async () => {
    await startWorker();
    const p = await openChat(1);
    const side = await openPanel();
    let release = (): void => {};
    world.slowWrite = new Promise<void>((r) => (release = r));
    world.localWriteFails = true;
    const id = app({ type: 'send_text', tab: 1, task: 't1', seq: 1, text: '[galamay results]\nok' });
    await pass(20);
    // The page of a worker that was started again tells again what it holds back.
    p.say({ k: 'parked', key: sendKey('t1', 1), on: true });
    release();
    world.slowWrite = null;
    await until(() => notices(side).length > 0, 'the word about the record');
    expect(world.sent.filter((m) => m['re'] === id)).toMatchObject([{ ok: false, error: 'chat_busy' }]);
    expect(p.of('send_text')).toEqual([]);
    expect(notices(side).map((n) => n.text)).toEqual([expect.stringContaining('could not save its record')]);
  });
});

describe('a chat page that opens right after a look for the app that found nothing', () => {
  it('does not look again within two seconds, and does after them', async () => {
    // Before the worker starts, which takes the function as it is then: the waits between tries are the same each run.
    vi.spyOn(Math, 'random').mockReturnValue(0.99);
    await startWorker();
    const side = await openPanel();
    quitApp();
    const link = (): Msg => snapshot(side)['link'] as Msg;
    /** Waits for a look begun since `tries` was counted to find nothing, and for the panel to hear of it. */
    const failedSince = async (tries: number): Promise<void> => {
      await until(() => world.tries > tries, 'a look');
      // The panel hears of the link a tenth of a second late at most; the next try is half a second off or more.
      await pass(150);
      await until(() => link()['kind'] === 'disconnected', 'a look that found nothing');
    };
    await pass(60_000);
    await failedSince(world.tries);
    const before = world.tries;
    await openChat(1);
    await failedSince(before);
    const looked = world.tries;
    await openChat(2);
    expect(world.tries).toBe(looked);
    expect(link()['kind']).toBe('disconnected');
    // Two seconds on, and just after a try of its own, the next one of which is far off.
    await pass(2000);
    await failedSince(world.tries);
    expect(link()['retryInMs']).toBeGreaterThan(1000);
    const later = world.tries;
    await openChat(3);
    await until(() => world.tries > later, 'the look for the third page');
  });
});

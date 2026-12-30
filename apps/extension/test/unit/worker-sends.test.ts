/**
 * What the app sends into a chat, through the background worker as a whole
 * (test/unit/worker-world.ts): results typed once and only once, whatever
 * happens to the page, the app, the browser or the store meanwhile, and the
 * app always told how it went (docs/protocol.md section 3 and section 9,
 * "Delivery").
 */
import { createHash } from 'node:crypto';
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { NOT_IN_USE, SWITCHED_OFF } from '../../src/shared/internal.ts';
import { answerTo, app, connected, conv, endWorker, hello, notices, only, openChat, openPanel, page, pass, quitApp, removed, resetWorld, running, snapshot, startWorker, tabIn, told, until, world, type Port } from './worker-world.ts';

const sha256Hex = (b: Uint8Array): string => createHash('sha256').update(b).digest('hex');
const TEXT = '[galamay results]\nok';
const send = (tab: number, seq = 1, more: Record<string, unknown> = {}): string => app({ type: 'send_text', tab, task: 't1', seq, text: TEXT, ...more });
/** The page's answer to the newest text it was given. */
const delivered = (p: Port, ok = true, error?: string): void => {
  const m = p.of('send_text').at(-1);
  p.say({ k: 'delivery', rid: m?.['rid'], key: m?.['key'], ok, ...(error !== undefined ? { error } : {}) });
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

describe('a result for the chat', () => {
  it('is typed by the page of its tab, and the app is told once it went out', async () => {
    const p = await openChat(1);
    const id = send(1);
    await pass(50);
    expect(only(p.of('send_text'))).toMatchObject({ text: TEXT, task: 't1' });
    expect(answerTo(id)).toBeUndefined();
    delivered(p);
    await pass(50);
    expect(answerTo(id)).toMatchObject({ type: 'delivery', ok: true });
  });

  it('asked for again is answered with the first result, and never typed twice', async () => {
    const p = await openChat(1);
    const first = send(1);
    await pass(50);
    // The app asks again while the page still types: both get the one answer.
    const meanwhile = send(1);
    await pass(50);
    delivered(p);
    await pass(50);
    const later = send(1);
    await pass(5000);
    for (const id of [first, meanwhile, later]) expect(answerTo(id)).toMatchObject({ ok: true });
    expect(p.of('send_text')).toHaveLength(1);
  });

  it('is typed again when it certainly did not go out, and not when nobody can know', async () => {
    const p = await openChat(1);
    send(1);
    await pass(50);
    delivered(p, false, 'chat_busy');
    await pass(50);
    const again = send(1);
    await pass(5000);
    expect(p.of('send_text')).toHaveLength(2);
    delivered(p, false, 'not_sent');
    await pass(50);
    expect(answerTo(again)).toMatchObject({ ok: false, error: 'not_sent' });
    const third = send(1);
    await pass(5000);
    expect(p.of('send_text')).toHaveLength(2);
    expect(answerTo(third)).toMatchObject({ ok: false, error: 'not_sent' });
  });

  it('without Galamay\'s mark in front is refused', async () => {
    const p = await openChat(1);
    const id = app({ type: 'send_text', tab: 1, task: 't1', seq: 1, text: 'hello there' });
    await pass(50);
    expect(answerTo(id)).toMatchObject({ ok: false, error: 'missing_marker' });
    expect(p.of('send_text')).toEqual([]);
  });

  it('is not typed in a chat Galamay is not used in, nor on a site switched off, and can be typed later', async () => {
    const p = page(1);
    await pass();
    p.say(hello(1));
    await pass();
    const settings = await openPanel();
    settings.say({ k: 'mode', mode: 'ask' });
    await pass(200);
    const notUsed = send(1);
    await pass(50);
    expect(answerTo(notUsed)).toMatchObject({ ok: false, error: NOT_IN_USE });
    const side = await openPanel();
    side.say({ k: 'switch', on: false, provider: 'claudeai' });
    await pass(200);
    expect((snapshot(side)['settings'] as { offSites: string[] }).offSites).toEqual(['claudeai']);
    p.say({ k: 'in_use', on: true, chatId: null, remember: false });
    await pass();
    const off = send(1);
    await pass(50);
    expect(answerTo(off)).toMatchObject({ ok: false, error: SWITCHED_OFF });
    side.say({ k: 'switch', on: true, provider: 'claudeai' });
    await pass(50);
    send(1);
    await pass(50);
    expect(p.of('send_text')).toHaveLength(1);
  });

  it('for a tab without a page is answered so, and typed once the page is there', async () => {
    const p = await openChat(1);
    p.close();
    await pass(50);
    const id = send(1);
    await pass(50);
    expect(answerTo(id)).toMatchObject({ ok: false, error: 'tab_not_available' });
    const back = await openChat(1);
    send(1);
    await pass(50);
    expect(back.of('send_text')).toHaveLength(1);
  });

  it('for a page that is gone without a word is answered so', async () => {
    const p = await openChat(1);
    p.broken = true;
    const id = send(1);
    await pass(50);
    expect(answerTo(id)).toMatchObject({ ok: false, error: 'tab_not_available' });
  });

  it('is final when the page is left while it types: it may have gone out', async () => {
    const p = await openChat(1);
    const id = send(1);
    await pass(50);
    p.close();
    await pass(50);
    expect(answerTo(id)).toMatchObject({ ok: false, error: 'page_left_during_send' });
    const back = await openChat(1);
    const again = send(1);
    await pass(5000);
    expect(back.of('send_text')).toEqual([]);
    expect(answerTo(again)).toMatchObject({ ok: false, error: 'page_left_during_send' });
  });

  it('is not typed when the page is left before its turn came', async () => {
    const p = await openChat(1);
    send(1);
    await pass(50);
    delivered(p);
    const second = send(1, 2);
    await pass(50);
    // The site's gap holds the second one; the page goes meanwhile.
    p.close();
    await pass(10_000);
    expect(p.of('send_text')).toHaveLength(1);
    expect(answerTo(second)).toMatchObject({ ok: false, error: 'page_left_during_send' });
  });

  it('is not typed when the user stopped the task before its turn came', async () => {
    const p = await openChat(1);
    app(running(1, 't1'));
    send(1);
    await pass(50);
    delivered(p);
    send(1, 2);
    await pass(50);
    app(running(1, 't1', { state: 'stopped', by_user: true }));
    await pass(10_000);
    expect(p.of('send_text')).toHaveLength(1);
  });

  it('is for the chat it came for: another chat opened while it waited its turn gets nothing', async () => {
    const p = await openChat(1, { chatId: 'abc' });
    send(1);
    await pass(50);
    expect(p.of('send_text')[0]).toMatchObject({ session: conv(1)['session'] });
    delivered(p);
    const second = send(1, 2);
    await pass(50);
    p.say({ k: 'state', chatId: 'other', session: 'another-session-01', state: 'ready' });
    await pass(10_000);
    expect(p.of('send_text')).toHaveLength(1);
    expect(answerTo(second)).toMatchObject({ ok: false, error: 'chat_changed' });
    // Final: asked for again, it is not typed into the other chat either.
    const again = send(1, 2);
    await pass(10_000);
    expect(answerTo(again)).toMatchObject({ ok: false, error: 'chat_changed' });
    expect(p.of('send_text')).toHaveLength(1);
  });

  it('names the chat it belongs to: when the tab shows another one, it is not typed', async () => {
    const p = await openChat(1, { chatId: 'abc' });
    const chat = String(told('chat_ready').at(-1)?.['chat']);
    const right = send(1, 1, { chat });
    await pass(50);
    expect(p.of('send_text')).toHaveLength(1);
    delivered(p);
    await pass(50);
    expect(answerTo(right)).toMatchObject({ ok: true });
    // The page went on while the app's message was on its way here.
    p.say({ k: 'state', chatId: 'other', session: 'another-session-01', state: 'ready' });
    const late = send(1, 2, { chat });
    await pass(10_000);
    expect(p.of('send_text')).toHaveLength(1);
    expect(answerTo(late)).toMatchObject({ ok: false, error: 'chat_changed' });
  });

  it('keeps the pace the user set for the site', async () => {
    const side = await openPanel();
    side.say({ k: 'pacing', provider: 'claudeai', ms: 10_000 });
    side.say({ k: 'pacing', provider: 'no-such-site', ms: 0 });
    const p = await openChat(1);
    send(1);
    await pass(50);
    delivered(p);
    send(1, 2);
    await pass(9000);
    expect(p.of('send_text')).toHaveLength(1);
    await pass(5000);
    expect(p.of('send_text')).toHaveLength(2);
    expect((snapshot(side)['settings'] as { pacing: unknown }).pacing).toEqual({ claudeai: 10_000 });
  });

  it('is not typed when its record cannot be stored: the app and the user are told', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    world.localWriteFails = true;
    const id = send(1);
    await pass(300);
    expect(p.of('send_text')).toEqual([]);
    expect(answerTo(id)).toMatchObject({ ok: false, error: 'not_recorded' });
    expect(notices(side).map((n) => n.text)).toEqual([expect.stringContaining('could not save its record')]);
    // The store takes writes again: the same text may be typed now.
    world.localWriteFails = false;
    send(1);
    await pass(50);
    expect(p.of('send_text')).toHaveLength(1);
  });

  it('is only answered by the tab it was given to', async () => {
    const p = await openChat(1);
    const other = await openChat(2);
    const id = send(1);
    await pass(50);
    const key = p.of('send_text')[0]?.['key'];
    other.say({ k: 'delivery', rid: 'r', key, ok: true });
    other.say({ k: 'parked', key, on: true });
    other.say({ k: 'held', key, on: true });
    await pass(200);
    expect(answerTo(id)).toBeUndefined();
    const side = await openPanel();
    expect(tabIn(side, 2)?.['activity']).toBeNull();
  });

  it('pressed in a background tab is answered as busy until the tab is shown, then with the result', async () => {
    const p = await openChat(1);
    const id = send(1);
    await pass(50);
    const key = p.of('send_text')[0]?.['key'];
    p.say({ k: 'parked', key, on: true });
    await pass(50);
    expect(answerTo(id)).toMatchObject({ ok: false, error: 'chat_busy' });
    const second = send(1);
    await pass(50);
    expect(answerTo(second)).toMatchObject({ ok: false, error: 'chat_busy' });
    p.say({ k: 'parked', key, on: false });
    delivered(p);
    await pass(50);
    const third = send(1);
    await pass(50);
    expect(answerTo(third)).toMatchObject({ ok: true });
    expect(p.of('send_text')).toHaveLength(1);
  });
});

describe('when the app or the worker goes away', () => {
  it('the result waits for the app: it asks again after it is back and is answered, nothing is typed twice', async () => {
    const p = await openChat(1);
    const id = send(1);
    await pass(50);
    quitApp();
    await pass(50);
    delivered(p);
    await pass(50);
    expect(answerTo(id)).toBeUndefined();
    world.appRuns = true;
    await until(connected);
    await pass(50);
    const again = send(1);
    await pass(50);
    expect(answerTo(again)).toMatchObject({ ok: true });
    expect(p.of('send_text')).toHaveLength(1);
  });

  it('a worker that ended while a page types leaves the send to that page', async () => {
    const p = await openChat(1);
    send(1);
    await pass(300);
    const key = p.of('send_text')[0]?.['key'];
    endWorker();
    await startWorker();
    const same = page(1);
    await pass();
    same.say(hello(1, { inflight: [key] }));
    same.say({ k: 'in_use', on: true, chatId: null, remember: false });
    await pass(50);
    const again = send(1);
    await pass(50);
    expect(answerTo(again)).toBeUndefined();
    same.say({ k: 'delivery', rid: 'r', key, ok: true });
    await pass(50);
    expect(answerTo(again)).toMatchObject({ ok: true });
    expect(same.of('send_text')).toEqual([]);
  });

  it('a worker that ended, with a page that no longer types it, counts it as possibly sent', async () => {
    await openChat(1);
    send(1);
    await pass(300);
    endWorker();
    await startWorker();
    const next = await openChat(1);
    const again = send(1);
    await pass(5000);
    expect(answerTo(again)).toMatchObject({ ok: false, error: 'page_left_during_send' });
    expect(next.of('send_text')).toEqual([]);
  });

  it('a browser that was closed while a page types never types it again', async () => {
    await openChat(1);
    send(1);
    await pass(300);
    endWorker();
    world.session.clear();
    await startWorker();
    expect(world.log).toContainEqual(expect.stringContaining('settled as possibly sent'));
    const next = await openChat(1);
    const again = send(1);
    await pass(5000);
    expect(answerTo(again)).toMatchObject({ ok: false, error: 'page_left_during_send' });
    expect(next.of('send_text')).toEqual([]);
  });

  it('a browser whose stores fail at the start still works, and says so in its log', async () => {
    endWorker();
    world.sessionFails = true;
    world.localWriteFails = true;
    await startWorker();
    expect(world.log).toContainEqual(expect.stringContaining('could not restore state'));
    world.localWriteFails = false;
    const p = await openChat(1);
    send(1);
    await pass(300);
    expect(p.of('send_text')).toHaveLength(1);
    expect(world.log).toContainEqual(expect.stringContaining('save failed'));
  });
});

describe('files with a result', () => {
  const bytes = new TextEncoder().encode('hello file');
  const file = (more: Record<string, unknown> = {}) => ({ id: 'a1', name: 'notes.txt', mime: 'text/plain', bytes: bytes.length, sha256: sha256Hex(bytes), ...more });
  const part = (re: string, more: Record<string, unknown> = {}) =>
    app({ type: 'attachment_part', re, task: 't1', attachment: 'a1', offset: 0, data: btoa('hello file'), last: true, ...more });
  const asked = async (): Promise<string> => {
    await until(() => told('get_attachment').length > 0, 'the question for the file');
    return String(told('get_attachment').at(-1)?.['id']);
  };

  it('are fetched, checked and handed to the page before the text', async () => {
    const p = await openChat(1);
    send(1, 1, { attachments: [file()] });
    part(await asked());
    await until(() => p.of('send_text').length > 0);
    expect(only(p.of('file'))).toMatchObject({ index: 0, name: 'notes.txt', mime: 'text/plain', b64: btoa('hello file') });
    expect(p.of('send_text')[0]).toMatchObject({ files: 1 });
    expect(p.got.findIndex((m) => m['k'] === 'file')).toBeLessThan(p.got.findIndex((m) => m['k'] === 'send_text'));
  });

  it.each([
    ['belongs to another file', { attachment: 'a2' }, ATTACH_WORDS.mismatch],
    ['belongs to another task', { task: 't2' }, ATTACH_WORDS.mismatch],
    ['is another part', { offset: 393_216 }, ATTACH_WORDS.mismatch],
    ['reads otherwise', { data: btoa('hello evil') }, ATTACH_WORDS.mismatch],
  ])('stop the send when the part %s', async (_, more, words) => {
    const p = await openChat(1);
    const id = send(1, 1, { attachments: [file()] });
    part(await asked(), more);
    await until(() => answerTo(id) !== undefined);
    expect(answerTo(id)).toMatchObject({ ok: false, error: words });
    expect(p.of('send_text')).toEqual([]);
  });

  it('stop the send when the app does not have the file, does not answer, or goes away', async () => {
    const p = await openChat(1);
    const refused = send(1, 1, { attachments: [file()] });
    app({ type: 'error', re: await asked(), code: 'unknown_attachment', message: 'gone' });
    await until(() => answerTo(refused) !== undefined);
    expect(answerTo(refused)).toMatchObject({ ok: false, error: ATTACH_WORDS.fetch });

    const silent = send(1, 2, { attachments: [file()] });
    await until(() => told('get_attachment').length === 2);
    await pass(21_000);
    expect(answerTo(silent)).toMatchObject({ ok: false, error: ATTACH_WORDS.fetch });
    // An answer after the time is up changes nothing.
    part(String(told('get_attachment')[1]?.['id']));

    send(1, 3, { attachments: [file()] });
    await until(() => told('get_attachment').length === 3);
    quitApp();
    await pass(200);
    expect(p.of('send_text')).toEqual([]);
    expect(p.of('file')).toEqual([]);
  });

  it('stop the send when the app went away between two parts', async () => {
    const big = new Uint8Array(393_216 + 10).fill(65);
    const p = await openChat(1);
    send(1, 1, { attachments: [file({ bytes: big.length, sha256: sha256Hex(big) })] });
    const first = await asked();
    // The first part arrives, and the app is gone before the next one can be asked for.
    part(first, { data: btoa('A'.repeat(393_216)), last: false });
    quitApp();
    await pass(200);
    expect(p.of('send_text')).toEqual([]);
    expect(told('get_attachment')).toHaveLength(1);
  });
});

describe('a message the app sends as the user (say)', () => {
  const say = (tab: number, more: Record<string, unknown> = {}): string => app({ type: 'say', tab, text: 'Good morning', ...more });
  const answered = (p: Port, ok = true, error?: string): void => p.say({ k: 'say_result', rid: p.of('say').at(-1)?.['rid'], ok, ...(error !== undefined ? { error } : {}) });

  it('goes to the page, and the page\'s answer to the app', async () => {
    const p = await openChat(1);
    const id = say(1);
    await pass(50);
    expect(only(p.of('say'))).toMatchObject({ text: 'Good morning' });
    p.say({ k: 'say_result', rid: 'another', ok: true });
    await pass();
    expect(answerTo(id)).toBeUndefined();
    answered(p, false, 'chat_busy');
    await pass(50);
    expect(answerTo(id)).toMatchObject({ ok: false, error: 'chat_busy' });
  });

  it('is refused for a tab nobody knows, a tab without a page, and a page that cannot be reached', async () => {
    const unknown = say(9);
    await pass(50);
    expect(answerTo(unknown)).toMatchObject({ ok: false, error: 'unknown_tab' });
    const p = await openChat(1);
    p.broken = true;
    const broken = say(1);
    await pass(50);
    expect(answerTo(broken)).toMatchObject({ ok: false, error: 'tab_not_available' });
    p.close();
    await pass(50);
    const left = say(1);
    await pass(50);
    expect(answerTo(left)).toMatchObject({ ok: false, error: 'tab_not_available' });
  });

  it('is only for the chat it was meant for', async () => {
    const p = await openChat(1, { chatId: 'abc' });
    const chat = String(told('chat_ready').at(-1)?.['chat']);
    const right = say(1, { chat });
    await pass(50);
    expect(p.of('say').at(-1)).toMatchObject({ conv: conv(1, 'abc') });
    answered(p);
    await pass(10_000);
    expect(answerTo(right)).toMatchObject({ ok: true });
    p.say({ k: 'state', ...conv(1, 'other'), state: 'ready' });
    const wrong = say(1, { chat });
    await pass(10_000);
    expect(answerTo(wrong)).toMatchObject({ ok: false, error: 'chat_changed' });
    expect(p.of('say')).toHaveLength(1);
  });

  it('"now" is busy while anything of Galamay\'s or the user\'s waits, and waits for nothing', async () => {
    const p = await openChat(1);
    p.say({ k: 'page_file', waiting: true });
    await pass();
    const file = say(1, { now: true });
    await pass(50);
    expect(answerTo(file)).toMatchObject({ ok: false, error: 'chat_busy' });
    p.say({ k: 'page_file', waiting: false });
    await pass();
    const first = say(1, { now: true });
    await pass(50);
    expect(p.of('say').at(-1)).toMatchObject({ now: true });
    const second = say(1, { now: true });
    await pass(10_000);
    expect(answerTo(second)).toMatchObject({ ok: false, error: 'chat_busy' });
    answered(p);
    await pass(50);
    expect(answerTo(first)).toMatchObject({ ok: true });
    p.say({ k: 'resend', at: Date.now() + 9000, attempt: 1, of: 3 });
    await pass();
    const waits = say(1, { now: true });
    await pass(50);
    expect(answerTo(waits)).toMatchObject({ ok: false, error: 'chat_busy' });
    p.say({ k: 'resend', at: null, attempt: 1, of: 3 });
    await pass();
    say(1, { now: true });
    await pass(50);
    expect(p.of('say')).toHaveLength(2);
  });

  it('that waited for its turn is dropped when the app that asked is gone, and one on a page that left is answered', async () => {
    const p = await openChat(1);
    const first = say(1);
    say(1);
    await pass(50);
    p.close();
    await pass(50);
    expect(answerTo(first)).toMatchObject({ ok: false, error: 'page_left_during_send' });
    const back = await openChat(1);
    say(1);
    quitApp();
    await pass(10_000);
    expect(back.of('say')).toEqual([]);
  });
});

describe('the site\'s own mode', () => {
  const ask = (tab: number, mode: 'chat' | 'task' = 'task'): string => app({ type: 'set_page_mode', tab, mode });
  const result = (p: Port, r: string, mode: string | null): void => p.say({ k: 'mode_result', rid: p.of('set_mode').at(-1)?.['rid'], result: r, mode });

  it('is switched by the page, and said as done only when the page shows it', async () => {
    const p = await openChat(1);
    const done = ask(1);
    await pass(50);
    expect(only(p.of('set_mode'))).toMatchObject({ mode: 'task', anyChat: false });
    p.say({ k: 'mode_result', rid: 'another', result: 'ok', mode: 'task' });
    result(p, 'ok', 'task');
    await pass(50);
    expect(answerTo(done)).toMatchObject({ type: 'page_mode_result', ok: true, mode: 'task' });
    const unchanged = ask(1, 'chat');
    await pass(50);
    result(p, 'already', null);
    await pass(50);
    expect(answerTo(unchanged)).toMatchObject({ ok: false, error: expect.stringContaining('did not change the mode') as string });
    const refused = ask(1, 'chat');
    await pass(50);
    result(p, 'not_ready', 'task');
    await pass(50);
    expect(answerTo(refused)).toMatchObject({ ok: false, mode: 'task', error: expect.stringContaining('not idle') as string });
  });

  it('is answered for a tab nobody knows, a page that cannot be reached and a page that was left', async () => {
    const unknown = ask(9);
    await pass(50);
    expect(answerTo(unknown)).toMatchObject({ ok: false, error: 'The extension does not know this tab.' });
    const p = await openChat(1);
    p.broken = true;
    const broken = ask(1);
    await pass(50);
    expect(answerTo(broken)).toMatchObject({ ok: false, error: 'The page of this tab is not available.' });
    p.broken = false;
    const left = ask(1);
    await pass(50);
    p.close();
    await pass(50);
    expect(answerTo(left)).toMatchObject({ ok: false, error: 'The page was left before it answered.' });
  });

  it('is not answered to an app that started again meanwhile', async () => {
    const p = await openChat(1);
    const id = ask(1);
    await pass(50);
    quitApp();
    world.appRuns = true;
    await until(connected);
    await pass(50);
    result(p, 'ok', 'task');
    await pass(50);
    expect(answerTo(id)).toBeUndefined();
  });
});

describe('a look at the page (probe)', () => {
  const found = (p: Port, ok = true): void =>
    p.say({ k: 'probe_result', rid: p.of('probe').at(-1)?.['rid'], ok, checks: [{ name: 'composer', found: 1, ok }], busy: false, composerChars: 0, trace: [{ at: 1, text: 'tab shown' }] });

  it('is answered with counts, with the trace only when asked', async () => {
    const p = await openChat(1);
    const plain = app({ type: 'probe', tab: 1 });
    await pass(50);
    found(p);
    await pass(50);
    expect(answerTo(plain)).toMatchObject({ type: 'probe_result', provider: 'claudeai', ok: true });
    expect(answerTo(plain)).not.toHaveProperty('trace');
    const traced = app({ type: 'probe', tab: 1, trace: true });
    await pass(50);
    found(p, false);
    await pass(50);
    expect((answerTo(traced)?.['trace'] as Array<{ text: string }>).map((t) => t.text)).toContainEqual(expect.stringContaining('bg chat_ready'));
    const side = await openPanel();
    expect(tabIn(side, 1)).toMatchObject({ probeFailed: true });
  });

  it('of a tab nobody knows is answered as not ok, and an app that is gone is not answered', async () => {
    const unknown = app({ type: 'probe', tab: 9, trace: true });
    await pass(20_000);
    expect(answerTo(unknown)).toMatchObject({ ok: false, provider: 'unknown' });
    const p = await openChat(1);
    const id = app({ type: 'probe', tab: 1 });
    await pass(50);
    quitApp();
    found(p);
    world.appRuns = true;
    await until(connected);
    await pass(50);
    expect(answerTo(id)).toBeUndefined();
  });
});

describe('a tab that closes', () => {
  it('is told to the app at once, and a page left only after a moment', async () => {
    const p = await openChat(1);
    await openChat(2);
    removed(1);
    await pass(50);
    expect(told('chat_closed').map((m) => m['tab'])).toEqual([1]);
    p.close();
    await pass(10_000);
    expect(told('chat_closed')).toHaveLength(1);
    app(running(2, 't1'));
    removed(99);
    await pass(50);
    expect(told('chat_closed')).toHaveLength(1);
  });

  it('while the page is away for good is told after the grace, not before, and not when it comes back', async () => {
    const p = await openChat(1);
    p.close();
    await pass(3000);
    expect(told('chat_closed')).toEqual([]);
    const back = await openChat(1);
    await pass(10_000);
    expect(told('chat_closed')).toEqual([]);
    // Left and closed at once: told one time.
    back.close();
    removed(1);
    await pass(10_000);
    expect(told('chat_closed').map((m) => m['tab'])).toEqual([1]);
    const third = await openChat(3);
    third.close();
    await pass(5000);
    expect(told('chat_closed').map((m) => m['tab'])).toEqual([1, 3]);
  });
});

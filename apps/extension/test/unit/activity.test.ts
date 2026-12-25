// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  NOT_SENT_WORDS,
  STILL_WORKING,
  activityText,
  deriveActivity,
  elapsedText,
  pageActivity,
  PAUSED_PAGE_WORDS,
  readActivity,
  type ActivityInput,
} from '../../src/shared/activity.ts';
import { StatusChip } from '../../src/content/chip.ts';
import { notTyped, parseBgToContent, parseContentMessage, parsePanelMessage } from '../../src/shared/internal.ts';
import { CHAT_BUSY, FREE_FOR_MS, HOLD_MAX_MS, Holds, sendWhenFree, type HoldResult } from '../../src/content/hold.ts';

const base: ActivityInput = { state: 'running', reason: null, cards: [], runningSince: new Map(), typing: false, held: false };

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  document.documentElement.replaceChildren(document.createElement('head'), document.createElement('body'));
});

describe('activity', () => {
  it('reads from the task, its cards and what the page does', () => {
    expect(deriveActivity({ ...base, state: 'done' })).toBeNull();
    expect(deriveActivity({ ...base, state: null })).toBeNull();
    expect(deriveActivity(base)).toEqual({ kind: 'ai' });
    expect(deriveActivity({ ...base, typing: true })).toEqual({ kind: 'typing' });
    expect(deriveActivity({ ...base, typing: true, held: true })).toEqual({ kind: 'held' });
    expect(deriveActivity({ ...base, state: 'waiting_approval', held: true })).toEqual({ kind: 'approval' });
    const cards = [{ id: 'k1', tool: 'fs.list', summary: 'List ~/Documents', status: 'running' as const }];
    expect(deriveActivity({ ...base, cards, runningSince: new Map([['k1', 1000]]) })).toEqual({ kind: 'running', call: 'List ~/Documents', tool: 'fs.list', since: 1000 });
    expect(deriveActivity({ ...base, state: 'paused', reason: 'The AI stopped.' })).toEqual({ kind: 'paused', reason: 'The AI stopped.' });
  });

  it('a pause for results typed but not sent says so and offers Send now', () => {
    const a = deriveActivity({
      ...base,
      state: 'paused',
      reason: 'Galamay could not type its message into the chat (not_sent). Check the chat, then send a message to let the task go on.',
    });
    expect(a).toEqual({ kind: 'paused', reason: NOT_SENT_WORDS, sendNow: true });
    expect(activityText(a ?? { kind: 'ai' }, 0)).toBe(`Paused: ${NOT_SENT_WORDS}`);
    expect(NOT_SENT_WORDS.startsWith('Galamay typed the results but could not send them')).toBe(true);
  });

  it('the activity and card progress the app sends, as in the fixtures of the protocol crate, are used first', () => {
    // task_state.activity.json and cards.progress.json
    const cards = [
      {
        id: 't1:1:c2',
        tool: 'mcp.blender.render',
        summary: 'Call render on blender.',
        status: 'running' as const,
        started_at: 1765300000000,
        progress: { done: 3, total: 10, message: 'Frame 3 of 10' },
      },
    ];
    const a = deriveActivity({ ...base, cards, engine: { kind: 'running', text: 'Running call 1 of 2: Call render on blender.' } });
    expect(a).toEqual({
      kind: 'running',
      text: 'Running call 1 of 2: Call render on blender.',
      call: 'Call render on blender.',
      tool: 'mcp.blender.render',
      since: 1765300000000,
      progress: 'Frame 3 of 10',
      count: '3 of 10',
    });
    expect(activityText(a ?? { kind: 'ai' }, 1765300042000)).toBe('Running call 1 of 2: Call render on blender, Frame 3 of 10, 42 s');
    expect(activityText({ kind: 'running', call: 'x', progress: '3 of 10' }, 0)).toBe('Running: x, 3 of 10');
    expect(deriveActivity({ ...base, engine: { kind: 'typing_results', text: 'Typing the results.' } })).toEqual({ kind: 'typing', text: 'Typing the results.' });
    // Galamay holding a message is known here first.
    expect(deriveActivity({ ...base, held: true, engine: { kind: 'typing_results', text: 'Typing the results.' } })).toEqual({ kind: 'held' });
    // task_state.paused_activity.json: the app's words, and Continue.
    const text = 'The AI sent two tool calls in a row that could not be read. Press Continue, or send a message in the chat, to let the task go on.';
    const p = deriveActivity({ ...base, state: 'paused', reason: 'The AI sent two tool calls in a row that could not be read.', engine: { kind: 'paused', text } });
    expect(p).toEqual({ kind: 'paused', reason: 'The AI sent two tool calls in a row that could not be read.', canContinue: true, text });
    expect(activityText(p ?? { kind: 'ai' }, 0)).toBe(`Paused: ${text}`);
    // An app that sends no activity: no Continue.
    expect(deriveActivity({ ...base, state: 'paused', reason: 'x' })?.canContinue).toBeUndefined();
    expect(deriveActivity({ ...base, engine: { kind: 'ended', text: '' } })).toEqual({ kind: 'ai' });
  });

  it('the page gets nothing from the computer of the user: the tool, counts and fixed words only', () => {
    const secret = 'C:/Users/me/Documents/taxes-2026.pdf';
    const page = pageActivity({ kind: 'running', text: `Reading ${secret}`, call: `Read ${secret}`, tool: 'fs.read', progress: secret, count: '3 of 10', since: 5 });
    expect(page).toEqual({ kind: 'running', call: 'fs.read', progress: '3 of 10', since: 5 });
    expect(activityText(page ?? { kind: 'ai' }, 42_005)).toBe('Running: fs.read, 3 of 10, 42 s');
    expect(pageActivity({ kind: 'paused', reason: `Could not read ${secret}` })).toEqual({ kind: 'paused', reason: PAUSED_PAGE_WORDS });
    expect(pageActivity({ kind: 'paused', reason: NOT_SENT_WORDS, sendNow: true })).toEqual({ kind: 'paused', reason: NOT_SENT_WORDS });
    expect(pageActivity({ kind: 'typing', text: secret })).toEqual({ kind: 'typing' });
    expect(pageActivity(null)).toBeNull();
  });

  it('says it in the agreed words', () => {
    expect(activityText({ kind: 'approval' }, 0)).toBe('Waiting for your answer');
    expect(activityText({ kind: 'running', call: 'fs.list', since: 0 }, 42_400)).toBe('Running: fs.list, 42 s');
    expect(activityText({ kind: 'typing' }, 0)).toBe('Typing the results');
    expect(activityText({ kind: 'ai' }, 0)).toBe('Waiting for the AI');
    expect(activityText({ kind: 'held' }, 0)).toBe('Waiting for the chat to be free');
    expect(activityText({ kind: 'paused', reason: 'The app stopped.' }, 0)).toBe('Paused: The app stopped.');
    expect(elapsedText(185_000)).toBe('3 min 5 s');
    // cards.progress.json: started_at and ends_at five minutes apart.
    expect(activityText({ kind: 'running', call: 'render', since: 1765300000000, endsAt: 1765300300000 }, 1765300042000)).toBe('Running: render, 42 s, 4 min 18 s left');
  });

  it('checks what crosses between the parts of the extension', () => {
    expect(readActivity({ kind: 'running', call: 'a', since: 5, extra: 1 })).toEqual({ kind: 'running', call: 'a', since: 5 });
    expect(readActivity({ kind: 'dancing' })).toBeNull();
    expect(parseBgToContent({ k: 'activity', a: null })).toEqual({ k: 'activity', a: null });
    expect(parseBgToContent({ k: 'activity', a: { kind: 'held' } })).toEqual({ k: 'activity', a: { kind: 'held' } });
    expect(parseBgToContent({ k: 'activity', a: { kind: 1 } })).toBeNull();
    expect(parseBgToContent({ k: 'send_typed' })).toEqual({ k: 'send_typed' });
    expect(parseContentMessage({ k: 'held', key: 't1:2', on: true })).toEqual({ k: 'held', key: 't1:2', on: true });
    expect(parseContentMessage({ k: 'held', key: 't1:2' })).toBeNull();
    expect(parsePanelMessage({ k: 'send_now', tab: 3 })).toEqual({ k: 'send_now', tab: 3 });
    expect(parsePanelMessage({ k: 'send_now', tab: -1 })).toBeNull();
    expect(parsePanelMessage({ k: 'continue', task: 't1' })).toEqual({ k: 'continue', task: 't1' });
  });
});

describe('the chip live line', () => {
  function captureRoots(): ShadowRoot[] {
    const roots: ShadowRoot[] = [];
    const original: unknown = Reflect.get(Element.prototype, 'attachShadow');
    vi.spyOn(Element.prototype, 'attachShadow').mockImplementation(function (this: Element, init: ShadowRootInit) {
      const root = Reflect.apply(original as (init: ShadowRootInit) => ShadowRoot, this, [init]);
      roots.push(root);
      return root;
    });
    return roots;
  }

  it('ticks while a call runs, shows the slim line then, and sits only in its closed shadow root', () => {
    vi.useFakeTimers();
    vi.setSystemTime(100_000);
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('working');
    chip.activity({ kind: 'running', call: 'fs.list', since: 100_000 });
    const root = roots[0];
    const live = root?.querySelector<HTMLElement>('.live');
    const note = root?.querySelector<HTMLElement>('.note');
    expect(live?.textContent).toBe('Running: fs.list, 0 s');
    expect(note?.hidden).toBe(false);
    expect(note?.textContent).toBe(STILL_WORKING);
    vi.advanceTimersByTime(42_000);
    expect(live?.textContent).toBe('Running: fs.list, 42 s');
    // Nothing in the page's own nodes: only the host at the end of <html>.
    expect(document.body.childElementCount).toBe(0);
    expect(document.documentElement.textContent).not.toContain('Running');
    chip.activity({ kind: 'ai' });
    expect(live?.textContent).toBe('Waiting for the AI');
    expect(note?.hidden).toBe(true);
    chip.activity(null);
    expect(live?.hidden).toBe(true);
    chip.dispose();
  });
});

describe('a send held while the chat is busy', () => {
  /** A chat page: busy until `freeAt`; a send types only when it is free. */
  function chat(freeAt: number) {
    const typed: string[] = [];
    const held: boolean[] = [];
    const isFree = (): boolean => Date.now() >= freeAt;
    const target = (text: string) => ({
      send: (): Promise<HoldResult> => {
        if (!isFree()) return Promise.resolve({ ok: false, error: 'composer_not_empty' });
        typed.push(text);
        return Promise.resolve({ ok: true });
      },
      isFree,
      held: (on: boolean) => held.push(on),
    });
    return { typed, held, target };
  }

  it('busy, then free: held a moment, typed once the chat has been free for 1.5 s', async () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    const c = chat(1000);
    const done = new Holds().deliver('t1', 'k1', c.target('results'));
    await vi.advanceTimersByTimeAsync(1000 + FREE_FOR_MS - 100);
    expect(c.typed).toEqual([]);
    await vi.advanceTimersByTimeAsync(400);
    await expect(done).resolves.toEqual({ ok: true });
    expect(c.typed).toEqual(['results']);
    expect(c.held).toEqual([true, false]);
  });

  it('the user types for five minutes: each attempt answers chat_busy within the hold, well inside the 30 s of the app, and the text goes once after they clear it', async () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    const c = chat(5 * 60_000);
    const holds = new Holds();
    const answers: string[] = [];
    // The app's loop: the same send_text again about 2 s after each chat_busy, never counted.
    for (let attempt = 0; attempt < 500; attempt++) {
      const started = Date.now();
      const p = holds.deliver('t1', 'k1', c.target('results'));
      await vi.advanceTimersByTimeAsync(HOLD_MAX_MS + 500);
      const r = await p;
      expect(Date.now() - started).toBeLessThan(30_000);
      if (r.ok) break;
      answers.push(r.error);
      expect(notTyped(r.error)).toBe(true);
      await vi.advanceTimersByTimeAsync(2000);
    }
    expect(new Set(answers)).toEqual(new Set([CHAT_BUSY]));
    expect(answers.length).toBeGreaterThan(40);
    expect(c.typed).toEqual(['results']);
  });

  it('a newer send of the same task while one is held: the held one is let go untyped, only the newer is typed', async () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    const c = chat(2000);
    const holds = new Holds();
    const older = holds.deliver('t1', 'k1', c.target('seq 1'));
    await vi.advanceTimersByTimeAsync(500);
    const newer = holds.deliver('t1', 'k2', c.target('seq 2'));
    await vi.advanceTimersByTimeAsync(300);
    await expect(older).resolves.toEqual({ ok: false, error: CHAT_BUSY });
    await vi.advanceTimersByTimeAsync(2000 + FREE_FOR_MS);
    await expect(newer).resolves.toEqual({ ok: true });
    expect(c.typed).toEqual(['seq 2']);
    // Another task's send is not touched.
    const other = holds.deliver('t2', 'k3', c.target('other'));
    await expect(other).resolves.toEqual({ ok: true });
  });

  it('is let go untyped when the user stops the work', async () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    const c = chat(2000);
    const holds = new Holds();
    const held = holds.deliver('t1', 'k1', c.target('results'));
    await vi.advanceTimersByTimeAsync(500);
    holds.letGo();
    await vi.advanceTimersByTimeAsync(10_000);
    await expect(held).resolves.toEqual({ ok: false, error: CHAT_BUSY });
    expect(c.typed).toEqual([]);
  });

  it('never holds a real failure', async () => {
    await expect(sendWhenFree({ send: () => Promise.resolve({ ok: false, error: 'provider_signed_out' }), isFree: () => true, held: () => undefined })).resolves.toEqual({
      ok: false,
      error: 'provider_signed_out',
    });
  });

  it('the task goes with send_text to the page', () => {
    expect(parseBgToContent({ k: 'send_text', rid: 'r', key: 'k', text: '[galamay results]', task: 't1' })).toEqual({ k: 'send_text', rid: 'r', key: 'k', text: '[galamay results]', task: 't1' });
    expect(parseBgToContent({ k: 'send_text', rid: 'r', key: 'k', text: 'x', task: 7 })).toBeNull();
  });
});

describe('the panel asks to stop one call', () => {
  it('checks the message', () => {
    expect(parsePanelMessage({ k: 'stop_call', task: 't1', callId: 'c2' })).toEqual({ k: 'stop_call', task: 't1', callId: 'c2' });
    expect(parsePanelMessage({ k: 'stop_call', task: 't1', callId: '' })).toBeNull();
    expect(parsePanelMessage({ k: 'stop_call', task: 't1' })).toBeNull();
  });
});
